//! An issue's own planning on the IPC (ADR-0012): the views the store keeps, and the command
//! that changes one part of it on one or many issues.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, queued};

/// What a status means: GitHub's category. The store reads whether an issue is open from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum StatusCategoryView {
    Backlog,
    Planned,
    Started,
    Completed,
    NotPlanned,
    Duplicate,
    Other,
}

impl From<engine::planning::StatusCategory> for StatusCategoryView {
    fn from(category: engine::planning::StatusCategory) -> Self {
        use engine::planning::StatusCategory as C;
        match category {
            C::Backlog => Self::Backlog,
            C::Planned => Self::Planned,
            C::Started => Self::Started,
            C::Completed => Self::Completed,
            C::NotPlanned => Self::NotPlanned,
            C::Duplicate => Self::Duplicate,
            C::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct IssueStatusView {
    pub name: String,
    pub category: StatusCategoryView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct IssueMilestoneView {
    pub number: u32,
    pub title: String,
}

/// An issue's status, priority, effort and milestone; any can be `null`. Priority and effort are
/// option names of the owner's fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct IssuePlanningView {
    pub status: Option<IssueStatusView>,
    pub priority: Option<String>,
    pub effort: Option<String>,
    pub milestone: Option<IssueMilestoneView>,
}

impl From<engine::planning::IssuePlanning> for IssuePlanningView {
    fn from(planning: engine::planning::IssuePlanning) -> Self {
        Self {
            status: planning.status.map(|s| IssueStatusView {
                name: s.name,
                category: s.category.into(),
            }),
            priority: planning.priority,
            effort: planning.effort,
            milestone: planning.milestone.map(|m| IssueMilestoneView {
                number: u32::try_from(m.number).unwrap_or(u32::MAX),
                title: m.title,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct StatusOptionView {
    pub id: String,
    pub name: String,
    pub category: StatusCategoryView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PlanningOptionView {
    pub id: String,
    pub name: String,
    /// GitHub's color name in capitals (`PINK`); empty when it sent none.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PlanningFieldView {
    pub id: String,
    pub options: Vec<PlanningOptionView>,
}

impl From<engine::planning::PlanningField> for PlanningFieldView {
    fn from(field: engine::planning::PlanningField) -> Self {
        Self {
            id: field.id,
            options: field
                .options
                .into_iter()
                .map(|o| PlanningOptionView {
                    id: o.id,
                    name: o.name,
                    color: o.color,
                })
                .collect(),
        }
    }
}

/// What a repository offers to plan with, keyed by `repo` (`owner/name`). `statuses` are the
/// ones a person can pick, in GitHub's order: not Duplicate, not Draft. `priority` and `effort`
/// are `null` for an owner without that field. `in_organization`: the owner is an organization,
/// not a personal account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RepoPlanningView {
    pub repo: String,
    pub in_organization: bool,
    pub statuses: Vec<StatusOptionView>,
    pub priority: Option<PlanningFieldView>,
    pub effort: Option<PlanningFieldView>,
}

impl From<engine::planning::RepoPlanning> for RepoPlanningView {
    fn from(planning: engine::planning::RepoPlanning) -> Self {
        let statuses = planning
            .pickable_statuses()
            .into_iter()
            .map(|s| StatusOptionView {
                id: s.id.clone(),
                name: s.name.clone(),
                category: s.category.into(),
            })
            .collect();
        Self {
            repo: planning.repo.full_name(),
            in_organization: planning.in_organization,
            statuses,
            priority: planning.priority.map(Into::into),
            effort: planning.effort.map(Into::into),
        }
    }
}

/// One change to the planning of the issues asked for, by option name (milestone by title).
/// `null` clears priority, effort or milestone; a status cannot be cleared.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind")]
pub enum PlanningChangeView {
    Status { name: String },
    Priority { name: Option<String> },
    Effort { name: Option<String> },
    Milestone { title: Option<String> },
}

impl From<PlanningChangeView> for engine::PlanningChange {
    fn from(change: PlanningChangeView) -> Self {
        match change {
            PlanningChangeView::Status { name } => Self::Status(name),
            PlanningChangeView::Priority { name } => Self::Priority(name),
            PlanningChangeView::Effort { name } => Self::Effort(name),
            PlanningChangeView::Milestone { title } => Self::Milestone(title),
        }
    }
}

/// What a new issue sets besides its text, by option name (milestone by title); `null` leaves
/// one unset, and with no status GitHub answers Backlog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NewIssuePlanningView {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub effort: Option<String>,
    pub milestone: Option<String>,
}

impl From<NewIssuePlanningView> for engine::NewIssuePlanning {
    fn from(planning: NewIssuePlanningView) -> Self {
        Self {
            status: planning.status,
            priority: planning.priority,
            effort: planning.effort,
            milestone: planning.milestone,
        }
    }
}

impl From<engine::NewIssuePlanning> for NewIssuePlanningView {
    fn from(planning: engine::NewIssuePlanning) -> Self {
        Self {
            status: planning.status,
            priority: planning.priority,
            effort: planning.effort,
            milestone: planning.milestone,
        }
    }
}

/// Changes one part of the planning of one or many issues at once. Fails, with nothing queued,
/// when a repository lacks the option, field or milestone named (the message names the
/// repository and what is missing). Never waits on GitHub: like `set_issue_state`.
#[tauri::command]
pub(crate) async fn set_issue_planning(
    app: AppHandle,
    state: State<'_, App>,
    issue_ids: Vec<String>,
    change: PlanningChangeView,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::SetIssuePlanning {
            issue_ids,
            change: change.into(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::planning::{
        IssueMilestone, IssuePlanning, IssueStatus, PlanningField, PlanningOption, RepoPlanning,
        StatusCategory, StatusOption,
    };

    #[test]
    fn every_status_category_reaches_the_ui_under_its_own_name() {
        use engine::planning::StatusCategory as C;
        let all = [
            (C::Backlog, StatusCategoryView::Backlog),
            (C::Planned, StatusCategoryView::Planned),
            (C::Started, StatusCategoryView::Started),
            (C::Completed, StatusCategoryView::Completed),
            (C::NotPlanned, StatusCategoryView::NotPlanned),
            (C::Duplicate, StatusCategoryView::Duplicate),
            (C::Other, StatusCategoryView::Other),
        ];
        for (engine_side, view) in all {
            assert_eq!(StatusCategoryView::from(engine_side), view);
        }
    }

    #[test]
    fn an_issues_planning_reaches_the_ui_whole_and_empty() {
        let view = IssuePlanningView::from(IssuePlanning {
            status: Some(IssueStatus {
                name: "Done".into(),
                category: StatusCategory::Completed,
            }),
            priority: Some("High".into()),
            effort: None,
            milestone: Some(IssueMilestone {
                number: 3,
                title: "v3".into(),
            }),
        });

        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "status": { "name": "Done", "category": "Completed" },
                "priority": "High",
                "effort": null,
                "milestone": { "number": 3, "title": "v3" },
            })
        );
        assert_eq!(
            serde_json::to_value(IssuePlanningView::from(IssuePlanning::default())).unwrap(),
            serde_json::json!({
                "status": null, "priority": null, "effort": null, "milestone": null
            })
        );
    }

    #[test]
    fn a_repository_offers_the_statuses_a_person_can_pick() {
        let option = |id: &str, name: &str, category| StatusOption {
            id: id.into(),
            name: name.into(),
            category,
        };
        let view = RepoPlanningView::from(RepoPlanning {
            repo: engine::model::RepoRef::new("kuxyy", "pard"),
            in_organization: true,
            statuses: vec![
                option("1", "Draft", StatusCategory::Backlog),
                option("2", "Backlog", StatusCategory::Backlog),
                option("3", "Not planned", StatusCategory::NotPlanned),
                option("4", "Duplicate", StatusCategory::Duplicate),
                option("5", "Mystery", StatusCategory::Other),
            ],
            priority: Some(PlanningField {
                id: "F".into(),
                options: vec![PlanningOption {
                    id: "O".into(),
                    name: "Urgent".into(),
                    color: "RED".into(),
                }],
            }),
            effort: None,
        });

        let names: Vec<_> = view.statuses.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Backlog", "Not planned", "Mystery"]);
        assert_eq!(view.repo, "kuxyy/pard");
        assert!(view.in_organization);
        assert_eq!(view.statuses[2].category, StatusCategoryView::Other);
        assert_eq!(view.priority.unwrap().options[0].color, "RED");
        assert_eq!(view.effort, None);
    }

    #[test]
    fn the_four_changes_reach_the_engine_by_name() {
        let parse = |json: serde_json::Value| -> engine::PlanningChange {
            serde_json::from_value::<PlanningChangeView>(json)
                .unwrap()
                .into()
        };

        assert_eq!(
            parse(serde_json::json!({ "kind": "Status", "name": "Done" })),
            engine::PlanningChange::Status("Done".into())
        );
        assert_eq!(
            parse(serde_json::json!({ "kind": "Priority", "name": null })),
            engine::PlanningChange::Priority(None)
        );
        assert_eq!(
            parse(serde_json::json!({ "kind": "Effort", "name": "Large" })),
            engine::PlanningChange::Effort(Some("Large".into()))
        );
        assert_eq!(
            parse(serde_json::json!({ "kind": "Milestone", "title": "v2" })),
            engine::PlanningChange::Milestone(Some("v2".into()))
        );
    }

    #[test]
    fn a_new_issues_picks_go_to_the_engine_and_come_back() {
        let view = NewIssuePlanningView {
            status: Some("Todo".into()),
            priority: None,
            effort: Some("Small".into()),
            milestone: Some("v1".into()),
        };

        let engine_side: engine::NewIssuePlanning = view.clone().into();

        assert_eq!(engine_side.status.as_deref(), Some("Todo"));
        assert_eq!(engine_side.milestone.as_deref(), Some("v1"));
        assert_eq!(NewIssuePlanningView::from(engine_side), view);
    }
}
