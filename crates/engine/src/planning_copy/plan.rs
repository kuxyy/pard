//! The rules of the copy (ADR-0012), pure: what the Project says, what the issues show and what
//! the repositories offer go in, a plan comes out. Nothing here reads or writes anything.

use std::collections::{BTreeMap, HashMap};

use super::detect::{
    detect, detect_estimate_choice, detect_milestone_field, priority_levels, status_meaning_known,
};
use super::project::{FieldOption, ProjectField, StatusMeaning};
use crate::github::{CopyHead, CopyItem, CopyItemKind, CopyValue};
use crate::model::{Issue, IssueState, RepoRef};
use crate::planning::{PlanningChange, RepoPlanning, StatusCategory};
use crate::releases::RepoMilestone;

/// Which Project field plays a role.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FieldPick {
    /// Guessed by name and type.
    #[default]
    Auto,
    /// The Project field with this id.
    Field(String),
    /// Copy nothing for this role.
    Off,
}

/// Where a Project status option goes when its name does not settle it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPick {
    /// The native status with this name.
    Native(String),
    /// Leave the issues with this option out.
    Skip,
}

/// What the user chose to change in the guesses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub status: FieldPick,
    pub priority: FieldPick,
    /// The iteration or milestone-like field.
    pub iteration: FieldPick,
    pub estimate: FieldPick,
    /// By the Project's option id.
    pub status_options: BTreeMap<String, StatusPick>,
}

/// A part of an issue's planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlannedField {
    Status,
    Priority,
    Effort,
    Milestone,
}

/// Why something is left out.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// A pull request or a draft.
    NotAnIssue,
    /// The Project's item is archived.
    Archived,
    /// The issue lives in a repository that is not among the chosen sources.
    NotChosen { repo: String },
    /// The issue is in a chosen repository but pard has not read it yet.
    NotInCache,
    /// The repository's planning options are not read yet.
    NoDefinitions { repo: String },
    /// A status is not copied onto a closed issue.
    IssueClosed,
    /// What is already planned wins.
    AlreadyPlanned { field: PlannedField },
    /// A status option with no native status by name or meaning.
    StatusUnmatched { option_id: String, option: String },
    /// The user left this status option out.
    StatusSkipped { option: String },
    /// The option maps to a closing status: the copy never closes an issue.
    WouldClose { option: String },
    /// A priority option with no option of the owner's Priority field by name or level.
    PriorityUnmatched { option_id: String, option: String },
    /// The owner has no Priority field.
    NoPriorityField { owner: String },
    /// An estimate option with no option of the owner's Effort field by name.
    EffortUnmatched { option_id: String, option: String },
    /// The owner has no Effort field.
    NoEffortField { owner: String },
    /// An iteration or milestone with no milestone of that title in the issue's repository.
    NoMilestone { title: String, repo: String },
    /// GitHub's Effort has options, not numbers.
    NumberEstimate,
}

/// Something left out, for this many items or issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub reason: Reason,
    pub count: usize,
}

/// What one issue gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueChange {
    pub issue_id: String,
    pub repo: RepoRef,
    pub number: u64,
    pub changes: Vec<PlanningChange>,
}

/// The Project fields the plan used, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsedFields {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub iteration: Option<String>,
    pub estimate: Option<String>,
}

/// How many issues change per field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldCounts {
    pub status: usize,
    pub priority: usize,
    pub effort: usize,
    pub milestone: usize,
}

/// What a copy would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub project_id: String,
    pub project_title: String,
    /// Items the Project has.
    pub items: usize,
    pub used: UsedFields,
    pub counts: FieldCounts,
    /// Issues that change in at least one field.
    pub issues_changed: usize,
    /// Per issue, in the Project's order.
    pub changes: Vec<IssueChange>,
    /// Sorted by reason.
    pub left_out: Vec<LeftOut>,
}

/// The Project field for a role: the user's pick, or the guess.
fn resolve<'a>(
    pick: &FieldPick,
    fields: &'a [ProjectField],
    guess: impl FnOnce() -> Option<&'a ProjectField>,
) -> Option<&'a ProjectField> {
    match pick {
        FieldPick::Auto => guess(),
        FieldPick::Field(id) => fields.iter().find(|f| f.id == *id),
        FieldPick::Off => None,
    }
}

/// What the item holds for `field`.
fn value_of<'a>(item: &'a CopyItem, field: Option<&ProjectField>) -> Option<&'a CopyValue> {
    let id = &field?.id;
    item.values.iter().find(|(f, _)| f == id).map(|(_, v)| v)
}

/// The option of `field` an item's value names.
fn option_of<'a>(
    field: Option<&'a ProjectField>,
    value: Option<&CopyValue>,
) -> Option<&'a FieldOption> {
    match value? {
        CopyValue::Option(id) => field?.options.iter().find(|o| o.id == *id),
        _ => None,
    }
}

fn same_repo(a: &RepoRef, b: &RepoRef) -> bool {
    a.owner.eq_ignore_ascii_case(&b.owner) && a.name.eq_ignore_ascii_case(&b.name)
}

/// Where a status option goes in `definition`, or why it goes nowhere.
enum StatusOutcome {
    Target(String),
    Closes,
    Unmatched,
}

fn native_status(definition: &RepoPlanning, name: &str) -> StatusOutcome {
    match definition
        .pickable_statuses()
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
    {
        Some(s) if s.category.is_closed() => StatusOutcome::Closes,
        Some(s) => StatusOutcome::Target(s.name.clone()),
        None => StatusOutcome::Unmatched,
    }
}

/// The native status for a Project option: the user's pick, else the same name, else the same
/// meaning.
fn status_outcome(
    definition: &RepoPlanning,
    option_name: &str,
    pick: Option<&StatusPick>,
) -> Option<StatusOutcome> {
    match pick {
        Some(StatusPick::Skip) => return None,
        Some(StatusPick::Native(name)) => return Some(native_status(definition, name)),
        None => {}
    }
    if !matches!(
        native_status(definition, option_name),
        StatusOutcome::Unmatched
    ) {
        return Some(native_status(definition, option_name));
    }
    let category = match status_meaning_known(option_name) {
        Some(StatusMeaning::Backlog) => StatusCategory::Backlog,
        Some(StatusMeaning::Todo) => StatusCategory::Planned,
        Some(StatusMeaning::InProgress) => StatusCategory::Started,
        Some(StatusMeaning::Done) => StatusCategory::Completed,
        Some(StatusMeaning::Canceled) => StatusCategory::NotPlanned,
        None => return Some(StatusOutcome::Unmatched),
    };
    Some(if category.is_closed() {
        StatusOutcome::Closes
    } else {
        definition
            .first_of(category)
            .map_or(StatusOutcome::Unmatched, |s| {
                StatusOutcome::Target(s.name.clone())
            })
    })
}

/// The option of the owner's Priority field for a Project option: the same name, else the same
/// level.
fn owner_priority(
    owner_options: &[crate::planning::PlanningOption],
    project_options: &[FieldOption],
    option: &FieldOption,
) -> Option<String> {
    if let Some(same) = owner_options
        .iter()
        .find(|o| o.name.eq_ignore_ascii_case(&option.name))
    {
        return Some(same.name.clone());
    }
    let index = project_options.iter().position(|o| o.id == option.id)?;
    let level = *priority_levels(project_options).get(index)?;
    let owner: Vec<FieldOption> = owner_options
        .iter()
        .map(|o| FieldOption {
            id: o.id.clone(),
            name: o.name.clone(),
        })
        .collect();
    priority_levels(&owner)
        .into_iter()
        .position(|l| l == level)
        .map(|i| owner_options[i].name.clone())
}

/// Plans the copy of `items` of `project` onto `issues`, the issues of the `chosen` repositories
/// as they show now, with what each repository offers (`definitions`) and its `milestones`.
pub fn plan(
    project: &CopyHead,
    items: &[CopyItem],
    issues: &[Issue],
    definitions: &[RepoPlanning],
    milestones: &[RepoMilestone],
    chosen: &[RepoRef],
    choices: &Choices,
) -> Plan {
    let fields = project.fields.as_slice();
    let guessed = detect(fields);
    let by_id = |id: Option<String>| id.and_then(|id| fields.iter().find(|f| f.id == id));
    let status_field = resolve(&choices.status, fields, || {
        by_id(guessed.status_field_id.clone())
    });
    let priority_field = resolve(&choices.priority, fields, || {
        by_id(guessed.priority_field_id.clone())
    });
    let milestone_field = resolve(&choices.iteration, fields, || {
        detect_milestone_field(fields)
    });
    let estimate_field = resolve(&choices.estimate, fields, || {
        by_id(guessed.estimate_field_id.clone()).or_else(|| {
            let taken: Vec<&str> = [status_field, priority_field]
                .into_iter()
                .flatten()
                .map(|f| f.id.as_str())
                .collect();
            detect_estimate_choice(fields, &taken)
        })
    });
    let issues_by_id: HashMap<&str, &Issue> =
        issues.iter().map(|i| (i.node_id.as_str(), i)).collect();

    let mut plan = Plan {
        project_id: project.id.clone(),
        project_title: project.title.clone(),
        items: items.len(),
        used: UsedFields {
            status: status_field.map(|f| f.id.clone()),
            priority: priority_field.map(|f| f.id.clone()),
            iteration: milestone_field.map(|f| f.id.clone()),
            estimate: estimate_field.map(|f| f.id.clone()),
        },
        ..Plan::default()
    };
    let mut left: BTreeMap<Reason, usize> = BTreeMap::new();
    let mut leave = |reason: Reason| *left.entry(reason).or_insert(0) += 1;

    for item in items {
        let CopyItemKind::Issue { node_id, repo, .. } = &item.kind else {
            leave(Reason::NotAnIssue);
            continue;
        };
        if item.archived {
            leave(Reason::Archived);
            continue;
        }
        if !chosen.iter().any(|c| same_repo(c, repo)) {
            leave(Reason::NotChosen {
                repo: repo.full_name(),
            });
            continue;
        }
        let Some(issue) = issues_by_id.get(node_id.as_str()) else {
            leave(Reason::NotInCache);
            continue;
        };
        let Some(definition) = definitions.iter().find(|d| same_repo(&d.repo, repo)) else {
            leave(Reason::NoDefinitions {
                repo: repo.full_name(),
            });
            continue;
        };
        let mut changes = Vec::new();

        // Status.
        let status_value = value_of(item, status_field);
        if let Some(option) = option_of(status_field, status_value) {
            let open = issue.state == IssueState::Open;
            let default_status = issue
                .planning
                .status
                .as_ref()
                .is_none_or(|s| s.category == StatusCategory::Backlog);
            if !open {
                leave(Reason::IssueClosed);
            } else if !default_status {
                leave(Reason::AlreadyPlanned {
                    field: PlannedField::Status,
                });
            } else {
                match status_outcome(
                    definition,
                    &option.name,
                    choices.status_options.get(&option.id),
                ) {
                    None => leave(Reason::StatusSkipped {
                        option: option.name.clone(),
                    }),
                    Some(StatusOutcome::Closes) => leave(Reason::WouldClose {
                        option: option.name.clone(),
                    }),
                    Some(StatusOutcome::Unmatched) => leave(Reason::StatusUnmatched {
                        option_id: option.id.clone(),
                        option: option.name.clone(),
                    }),
                    Some(StatusOutcome::Target(name)) => {
                        let backlog = definition
                            .status_named(&name)
                            .is_some_and(|s| s.category == StatusCategory::Backlog);
                        // Backlog is where an issue with none already is.
                        if !backlog {
                            plan.counts.status += 1;
                            changes.push(PlanningChange::Status(name));
                        }
                    }
                }
            }
        }

        // Priority.
        let priority_value = value_of(item, priority_field);
        if let (Some(field), Some(option)) =
            (priority_field, option_of(priority_field, priority_value))
        {
            if issue.planning.priority.is_some() {
                leave(Reason::AlreadyPlanned {
                    field: PlannedField::Priority,
                });
            } else if let Some(owned) = &definition.priority {
                match owner_priority(&owned.options, &field.options, option) {
                    Some(name) => {
                        plan.counts.priority += 1;
                        changes.push(PlanningChange::Priority(Some(name)));
                    }
                    None => leave(Reason::PriorityUnmatched {
                        option_id: option.id.clone(),
                        option: option.name.clone(),
                    }),
                }
            } else {
                leave(Reason::NoPriorityField {
                    owner: repo.owner.clone(),
                });
            }
        }

        // Estimate.
        let estimate_value = value_of(item, estimate_field);
        if let Some(CopyValue::Number(_)) = estimate_value {
            leave(Reason::NumberEstimate);
        } else if let Some(option) = option_of(estimate_field, estimate_value) {
            if issue.planning.effort.is_some() {
                leave(Reason::AlreadyPlanned {
                    field: PlannedField::Effort,
                });
            } else if let Some(owned) = &definition.effort {
                match owned.option_named(&option.name) {
                    Some(same) => {
                        plan.counts.effort += 1;
                        changes.push(PlanningChange::Effort(Some(same.name.clone())));
                    }
                    None => leave(Reason::EffortUnmatched {
                        option_id: option.id.clone(),
                        option: option.name.clone(),
                    }),
                }
            } else {
                leave(Reason::NoEffortField {
                    owner: repo.owner.clone(),
                });
            }
        }

        // Milestone.
        let milestone_value = value_of(item, milestone_field);
        let wanted = match milestone_value {
            Some(CopyValue::Iteration(title)) => Some(title.clone()),
            Some(CopyValue::Option(_)) => {
                option_of(milestone_field, milestone_value).map(|o| o.name.clone())
            }
            _ => None,
        };
        if let Some(title) = wanted {
            if issue.planning.milestone.is_some() {
                leave(Reason::AlreadyPlanned {
                    field: PlannedField::Milestone,
                });
            } else if let Some(existing) = milestones
                .iter()
                .find(|m| same_repo(&m.repo, repo) && m.title.eq_ignore_ascii_case(&title))
            {
                plan.counts.milestone += 1;
                changes.push(PlanningChange::Milestone(Some(existing.title.clone())));
            } else {
                leave(Reason::NoMilestone {
                    title,
                    repo: repo.full_name(),
                });
            }
        }

        if !changes.is_empty() {
            plan.issues_changed += 1;
            plan.changes.push(IssueChange {
                issue_id: issue.node_id.clone(),
                repo: issue.repo.clone(),
                number: issue.number,
                changes,
            });
        }
    }
    plan.left_out = left
        .into_iter()
        .map(|(reason, count)| LeftOut { reason, count })
        .collect();
    plan
}
