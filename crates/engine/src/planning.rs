//! The issue's own planning (ADR-0012): the native status, the owner's Priority and Effort issue
//! fields and the milestone, and what a repository offers for each.
//!
//! Status, priority, effort and milestone ride on the issue (`RemoteIssue::planning`). The
//! options a repository offers (`RepoPlanning`) are read by their own Reader, because they change
//! rarely and cost one GraphQL point for every chosen repository together.

use serde::{Deserialize, Serialize};

use crate::model::RepoRef;

/// What a status means, GitHub's `category.key`. The statuses themselves are fixed by GitHub;
/// the category says whether the issue is open and what stage it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusCategory {
    Backlog,
    Planned,
    Started,
    Completed,
    NotPlanned,
    Duplicate,
    /// A key this build does not know: the status shows as it is and counts as open.
    Other,
}

impl StatusCategory {
    /// From GitHub's key, in any case: `backlog`, `not_planned`.
    pub fn parse(key: &str) -> StatusCategory {
        match key.to_ascii_lowercase().as_str() {
            "backlog" => StatusCategory::Backlog,
            "planned" => StatusCategory::Planned,
            "started" => StatusCategory::Started,
            "completed" => StatusCategory::Completed,
            "not_planned" => StatusCategory::NotPlanned,
            "duplicate" => StatusCategory::Duplicate,
            _ => StatusCategory::Other,
        }
    }

    /// Whether GitHub closes an issue that has a status of this category.
    pub fn is_closed(self) -> bool {
        matches!(
            self,
            StatusCategory::Completed | StatusCategory::NotPlanned | StatusCategory::Duplicate
        )
    }
}

/// An issue's status as the cache holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueStatus {
    pub name: String,
    pub category: StatusCategory,
}

/// The milestone an issue belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueMilestone {
    pub number: u64,
    pub title: String,
}

/// Everything planning-related one issue carries. Any part can be missing: an issue created
/// before statuses existed, an owner with no Priority field, no milestone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuePlanning {
    pub status: Option<IssueStatus>,
    /// The option name of the owner's single-select field named "Priority".
    pub priority: Option<String>,
    /// The option name of the owner's single-select field named "Effort".
    pub effort: Option<String>,
    pub milestone: Option<IssueMilestone>,
}

/// The name of the field that plays priority, ignoring case.
pub const PRIORITY_FIELD: &str = "Priority";
/// The name of the field that plays effort, ignoring case.
pub const EFFORT_FIELD: &str = "Effort";

/// A status a repository offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusOption {
    /// GitHub's node id (`IS_kgAD`).
    pub id: String,
    pub name: String,
    pub category: StatusCategory,
}

/// An option of a single-select issue field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanningOption {
    pub id: String,
    pub name: String,
    /// GitHub's color name in capitals (`PINK`, `RED`); empty when it sent none.
    pub color: String,
}

/// A single-select issue field of the repository's owner, with its options in GitHub's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanningField {
    pub id: String,
    pub options: Vec<PlanningOption>,
}

/// What a repository offers to plan with: the statuses in GitHub's order, and the owner's
/// Priority and Effort fields when it has them. Who can turn those fields on depends on the owner:
/// `in_organization` tells an organization from a personal account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPlanning {
    pub repo: RepoRef,
    pub in_organization: bool,
    pub statuses: Vec<StatusOption>,
    pub priority: Option<PlanningField>,
    pub effort: Option<PlanningField>,
}

impl RepoPlanning {
    /// The statuses pard offers: Duplicate needs another issue's id, and Draft is for items
    /// that are not an issue yet.
    pub fn pickable_statuses(&self) -> Vec<&StatusOption> {
        self.statuses
            .iter()
            .filter(|s| {
                s.category != StatusCategory::Duplicate && !s.name.eq_ignore_ascii_case("Draft")
            })
            .collect()
    }

    /// The first status of `category` other than Draft: where closing and reopening an issue
    /// land.
    pub fn first_of(&self, category: StatusCategory) -> Option<&StatusOption> {
        self.pickable_statuses()
            .into_iter()
            .find(|s| s.category == category)
    }

    /// The status called `name`, ignoring case.
    pub fn status_named(&self, name: &str) -> Option<&StatusOption> {
        self.statuses
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Whether every name the issue's planning shows is one this repository offers. An issue
    /// that shows something else means the definitions are out of date.
    pub fn knows(&self, planning: &IssuePlanning) -> bool {
        let option_known = |field: &Option<PlanningField>, name: &Option<String>| match name {
            None => true,
            Some(name) => field
                .as_ref()
                .is_some_and(|f| f.options.iter().any(|o| o.name.eq_ignore_ascii_case(name))),
        };
        planning
            .status
            .as_ref()
            .is_none_or(|s| self.status_named(&s.name).is_some())
            && option_known(&self.priority, &planning.priority)
            && option_known(&self.effort, &planning.effort)
    }
}

impl PlanningField {
    /// The option called `name`, ignoring case.
    pub fn option_named(&self, name: &str) -> Option<&PlanningOption> {
        self.options
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name))
    }
}

/// One change of an issue's planning, by option NAME and milestone TITLE: an action can cover
/// issues of several repositories, whose ids differ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanningChange {
    Status(String),
    /// `None` clears the field.
    Priority(Option<String>),
    Effort(Option<String>),
    /// The milestone's title; `None` clears it.
    Milestone(Option<String>),
}

/// What the new-issue form picked, by name (`None`: leave it to GitHub, which starts an issue
/// in Backlog).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewIssuePlanning {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub effort: Option<String>,
    pub milestone: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_category_key_is_parsed_in_any_case_and_an_unknown_one_is_open() {
        assert_eq!(StatusCategory::parse("backlog"), StatusCategory::Backlog);
        assert_eq!(StatusCategory::parse("PLANNED"), StatusCategory::Planned);
        assert_eq!(StatusCategory::parse("started"), StatusCategory::Started);
        assert_eq!(
            StatusCategory::parse("completed"),
            StatusCategory::Completed
        );
        assert_eq!(
            StatusCategory::parse("not_planned"),
            StatusCategory::NotPlanned
        );
        assert_eq!(
            StatusCategory::parse("duplicate"),
            StatusCategory::Duplicate
        );
        let other = StatusCategory::parse("shiny_new");
        assert_eq!(other, StatusCategory::Other);
        assert!(!other.is_closed());
    }

    #[test]
    fn only_completed_not_planned_and_duplicate_are_closed() {
        let closed: Vec<bool> = [
            StatusCategory::Backlog,
            StatusCategory::Planned,
            StatusCategory::Started,
            StatusCategory::Completed,
            StatusCategory::NotPlanned,
            StatusCategory::Duplicate,
            StatusCategory::Other,
        ]
        .into_iter()
        .map(StatusCategory::is_closed)
        .collect();
        assert_eq!(closed, [false, false, false, true, true, true, false]);
    }

    fn status(id: &str, name: &str, category: StatusCategory) -> StatusOption {
        StatusOption {
            id: id.into(),
            name: name.into(),
            category,
        }
    }

    fn repo_planning() -> RepoPlanning {
        RepoPlanning {
            repo: RepoRef::new("kuxyy", "pard"),
            in_organization: false,
            statuses: vec![
                status("IS_1", "Draft", StatusCategory::Backlog),
                status("IS_2", "Backlog", StatusCategory::Backlog),
                status("IS_3", "Todo", StatusCategory::Planned),
                status("IS_6", "Done", StatusCategory::Completed),
                status("IS_8", "Duplicate", StatusCategory::Duplicate),
            ],
            priority: Some(PlanningField {
                id: "IF_p".into(),
                options: vec![PlanningOption {
                    id: "O_1".into(),
                    name: "Urgent".into(),
                    color: "RED".into(),
                }],
            }),
            effort: None,
        }
    }

    #[test]
    fn pard_never_offers_duplicate_or_draft() {
        let planning = repo_planning();
        let names: Vec<&str> = planning
            .pickable_statuses()
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["Backlog", "Todo", "Done"]);
    }

    #[test]
    fn closing_and_reopening_land_on_the_first_pickable_status_of_the_category() {
        let planning = repo_planning();
        assert_eq!(
            planning.first_of(StatusCategory::Backlog).map(|s| &*s.id),
            Some("IS_2"),
            "Draft is also backlog but is skipped"
        );
        assert_eq!(
            planning.first_of(StatusCategory::Completed).map(|s| &*s.id),
            Some("IS_6")
        );
        assert!(planning.first_of(StatusCategory::Started).is_none());
    }

    #[test]
    fn definitions_know_what_an_issue_shows_only_when_every_name_is_offered() {
        let planning = repo_planning();
        let mut shown = IssuePlanning::default();
        assert!(planning.knows(&shown), "an empty planning is always known");
        shown.status = Some(IssueStatus {
            name: "todo".into(),
            category: StatusCategory::Planned,
        });
        shown.priority = Some("URGENT".into());
        assert!(planning.knows(&shown), "names match ignoring case");
        shown.effort = Some("High".into());
        assert!(!planning.knows(&shown), "no Effort field offered");
        shown.effort = None;
        shown.priority = Some("Someday".into());
        assert!(!planning.knows(&shown), "an unknown option");
        shown.priority = None;
        shown.status = Some(IssueStatus {
            name: "Shipping".into(),
            category: StatusCategory::Started,
        });
        assert!(!planning.knows(&shown), "an unknown status");
    }

    #[test]
    fn a_field_option_is_found_by_name_ignoring_case() {
        let planning = repo_planning();
        let field = planning.priority.as_ref().unwrap();
        assert_eq!(field.option_named("urgent").map(|o| &*o.id), Some("O_1"));
        assert!(field.option_named("High").is_none());
    }
}
