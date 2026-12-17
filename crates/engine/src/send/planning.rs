//! Writes of an issue's planning (ADR-0012): status, priority, effort and milestone, and what a
//! new issue is created with.
//!
//! An action names an option and a milestone by NAME. It is resolved against each issue's own
//! repository before anything is queued, because one action can cover repositories of different
//! owners whose ids differ. Each change keeps the base value shown when it was made, so the
//! conflict rules are those of every other field.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{ActionError, Mutation, ParsedQueue, load_shown_issues, queue_multi_issue_changes};
use crate::db::Storage;
use crate::github::{FieldChoice, IssuePlanningChange, NewIssuePicks, PlanningOp};
use crate::model::{Issue, IssueState, Label, NEW_ISSUE_PREFIX, RemoteIssue, RepoRef};
use crate::planning::{
    IssueMilestone, IssuePlanning, IssueStatus, NewIssuePlanning, PlanningChange, RepoPlanning,
    StatusCategory,
};
use crate::replica::planning as definitions;
use crate::replica::{self, Changed, overlay, write_queue};

/// Which part of an issue's planning a write sets. Each is its own field for conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Part {
    Status,
    Priority,
    Effort,
    Milestone,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Status => "Status",
            Part::Priority => "Priority",
            Part::Effort => "Effort",
            Part::Milestone => "Milestone",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Part::Status => "planning:status",
            Part::Priority => "planning:priority",
            Part::Effort => "planning:effort",
            Part::Milestone => "planning:milestone",
        }
    }
}

/// What a write sets a part to: the name the cache shows and the ids GitHub needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Target {
    /// The status, option or milestone `node_id`.
    pub(crate) id: String,
    /// The status or option name, or the milestone's title.
    pub(crate) name: String,
    /// A status's category: whether the issue then shows closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) category: Option<StatusCategory>,
    /// A milestone's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) number: Option<u64>,
}

impl Target {
    /// Shows this target in `planning`, as `part`.
    fn show(&self, part: Part, planning: &mut IssuePlanning) {
        match part {
            Part::Status => {
                planning.status = Some(IssueStatus {
                    name: self.name.clone(),
                    category: self.category.unwrap_or(StatusCategory::Other),
                });
            }
            Part::Priority => planning.priority = Some(self.name.clone()),
            Part::Effort => planning.effort = Some(self.name.clone()),
            Part::Milestone => {
                planning.milestone = Some(IssueMilestone {
                    number: self.number.unwrap_or(0),
                    title: self.name.clone(),
                });
            }
        }
    }
}

/// The value `part` has in `planning`, as the text conflicts compare.
fn text_of(part: Part, planning: &IssuePlanning) -> Option<String> {
    match part {
        Part::Status => planning.status.as_ref().map(|s| s.name.clone()),
        Part::Priority => planning.priority.clone(),
        Part::Effort => planning.effort.clone(),
        Part::Milestone => planning.milestone.as_ref().map(|m| m.title.clone()),
    }
}

/// One change of an issue's planning, a write queue entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Write {
    pub(crate) issue_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) part: Part,
    /// The issue field's id, for priority and effort: clearing needs it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) field_id: Option<String>,
    /// `None` clears the part.
    pub(crate) target: Option<Target>,
    /// The part's value when the change was made: `None` when it was empty.
    pub(crate) base: Option<String>,
    /// Made on an issue created in pard and not confirmed: GitHub's own default (Backlog) is not
    /// a change made on GitHub, so the base is not compared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) on_new_issue: bool,
}

impl Write {
    /// Applies the change to an issue, as the overlay shows it. A status also opens or closes it.
    pub(crate) fn apply_issue(&self, issue: &mut Issue) {
        match &self.target {
            Some(target) => {
                target.show(self.part, &mut issue.planning);
                if self.part == Part::Status {
                    issue.state = state_of(target.category);
                }
            }
            None => match self.part {
                Part::Status => {}
                Part::Priority => issue.planning.priority = None,
                Part::Effort => issue.planning.effort = None,
                Part::Milestone => issue.planning.milestone = None,
            },
        }
    }

    /// Applies the change to what a new issue's form picked.
    pub(crate) fn apply_pick(&self, picks: &mut NewIssuePlanning) {
        let pick = match self.part {
            Part::Status => &mut picks.status,
            Part::Priority => &mut picks.priority,
            Part::Effort => &mut picks.effort,
            Part::Milestone => &mut picks.milestone,
        };
        *pick = self.target.as_ref().map(|t| t.name.clone());
    }

    pub(crate) fn field_key(&self) -> (&str, &str) {
        (&self.issue_id, self.part.key())
    }

    pub(crate) fn target_text(&self) -> Option<String> {
        self.target.as_ref().map(|t| t.name.clone())
    }

    pub(crate) fn base_text(&self) -> Option<String> {
        self.base.clone()
    }

    pub(crate) fn with_base(&self, base: Option<String>) -> Write {
        Write {
            base,
            ..self.clone()
        }
    }

    /// The name of the part, for the reason GitHub's value won.
    pub(crate) fn part_name(&self) -> &'static str {
        self.part.name()
    }

    /// What GitHub holds for this part of `issue`, as last read.
    pub(crate) fn remote_text(&self, issue: &RemoteIssue) -> Option<String> {
        text_of(self.part, &issue.planning)
    }

    /// What to ask of GitHub.
    pub(crate) fn change(&self) -> IssuePlanningChange {
        let target_id = self.target.as_ref().map(|t| t.id.clone());
        let op = match self.part {
            Part::Status => PlanningOp::Status {
                status_id: target_id.unwrap_or_default(),
            },
            Part::Priority | Part::Effort => PlanningOp::Field {
                field_id: self.field_id.clone().unwrap_or_default(),
                option_id: target_id,
            },
            Part::Milestone => PlanningOp::Milestone {
                milestone_id: target_id,
            },
        };
        IssuePlanningChange {
            issue_id: self.issue_id.clone(),
            repo: self.repo.clone(),
            op,
        }
    }
}

fn state_of(category: Option<StatusCategory>) -> IssueState {
    if category.is_some_and(StatusCategory::is_closed) {
        IssueState::Closed
    } else {
        IssueState::Open
    }
}

/// What a new issue is created with, resolved against its repository: the targets with their
/// ids, and the label names the form picked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewPicks {
    pub(crate) status: Option<Target>,
    pub(crate) priority: Option<Target>,
    pub(crate) priority_field_id: Option<String>,
    pub(crate) effort: Option<Target>,
    pub(crate) effort_field_id: Option<String>,
    pub(crate) milestone: Option<Target>,
    pub(crate) labels: Vec<Label>,
}

impl NewPicks {
    /// Shows the picks on a new issue not confirmed yet.
    pub(crate) fn apply_to(&self, issue: &mut Issue) {
        for (part, target) in [
            (Part::Status, &self.status),
            (Part::Priority, &self.priority),
            (Part::Effort, &self.effort),
            (Part::Milestone, &self.milestone),
        ] {
            if let Some(target) = target {
                target.show(part, &mut issue.planning);
            }
        }
        if let Some(status) = &self.status {
            issue.state = state_of(status.category);
        }
        issue.labels.clone_from(&self.labels);
    }

    /// What `createIssue` takes.
    pub(crate) fn to_github(&self) -> NewIssuePicks {
        let field = |field_id: &Option<String>, target: &Option<Target>| {
            Some(FieldChoice {
                field_id: field_id.clone()?,
                option_id: target.as_ref()?.id.clone(),
            })
        };
        NewIssuePicks {
            status_id: self.status.as_ref().map(|t| t.id.clone()),
            milestone_id: self.milestone.as_ref().map(|t| t.id.clone()),
            fields: [
                field(&self.priority_field_id, &self.priority),
                field(&self.effort_field_id, &self.effort),
            ]
            .into_iter()
            .flatten()
            .collect(),
            labels: self.labels.iter().map(|l| l.name.clone()).collect(),
        }
    }

    /// The names the form picked, for a refused create to hand back.
    pub(crate) fn names(&self) -> (NewIssuePlanning, Vec<String>) {
        let name = |t: &Option<Target>| t.as_ref().map(|t| t.name.clone());
        (
            NewIssuePlanning {
                status: name(&self.status),
                priority: name(&self.priority),
                effort: name(&self.effort),
                milestone: name(&self.milestone),
            },
            self.labels.iter().map(|l| l.name.clone()).collect(),
        )
    }
}

fn missing(repo: &RepoRef, what: impl Into<String>) -> ActionError {
    ActionError::NoPlanning {
        repo: repo.full_name(),
        missing: what.into(),
    }
}

/// A repository's definitions, or why there are none.
fn definition_of(storage: &Storage, repo: &RepoRef) -> Result<RepoPlanning, ActionError> {
    let repo_owned = repo.clone();
    storage
        .cache_reader
        .call(move |c| definitions::read_one(c, &repo_owned))?
        .ok_or_else(|| missing(repo, "planning options read yet"))
}

fn status_target(repo: &RepoRef, def: &RepoPlanning, name: &str) -> Result<Target, ActionError> {
    let status = def
        .pickable_statuses()
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| missing(repo, format!("status {name}")))?;
    Ok(Target {
        id: status.id.clone(),
        name: status.name.clone(),
        category: Some(status.category),
        number: None,
    })
}

/// The field and the option called `name` of a priority or effort field.
fn option_target(
    repo: &RepoRef,
    field: &Option<crate::planning::PlanningField>,
    field_name: &str,
    name: &str,
) -> Result<(String, Target), ActionError> {
    let field = field
        .as_ref()
        .ok_or_else(|| missing(repo, format!("{field_name} field")))?;
    let option = field
        .option_named(name)
        .ok_or_else(|| missing(repo, format!("{field_name} option {name}")))?;
    Ok((
        field.id.clone(),
        Target {
            id: option.id.clone(),
            name: option.name.clone(),
            category: None,
            number: None,
        },
    ))
}

fn milestone_target(storage: &Storage, repo: &RepoRef, title: &str) -> Result<Target, ActionError> {
    let (repo_owned, title_owned) = (repo.clone(), title.to_string());
    let (id, number, name) = storage
        .cache_reader
        .call(move |c| definitions::milestone_titled(c, &repo_owned, &title_owned))?
        .ok_or_else(|| missing(repo, format!("milestone {title}")))?;
    Ok(Target {
        id,
        name,
        category: None,
        number: Some(number),
    })
}

/// A change resolved for one repository.
struct Resolved {
    part: Part,
    field_id: Option<String>,
    target: Option<Target>,
}

fn resolve(
    storage: &Storage,
    repo: &RepoRef,
    shown: &IssuePlanning,
    change: &PlanningChange,
) -> Result<Option<Resolved>, ActionError> {
    let (part, name) = match change {
        PlanningChange::Status(name) => (Part::Status, Some(name.as_str())),
        PlanningChange::Priority(name) => (Part::Priority, name.as_deref()),
        PlanningChange::Effort(name) => (Part::Effort, name.as_deref()),
        PlanningChange::Milestone(name) => (Part::Milestone, name.as_deref()),
    };
    let Some(name) = name else {
        // Clearing: nothing to clear when it shows nothing.
        if text_of(part, shown).is_none() {
            return Ok(None);
        }
        let field_id = match part {
            Part::Priority => definition_of(storage, repo)?
                .priority
                .map(|f| f.id)
                .ok_or_else(|| missing(repo, "Priority field"))?
                .into(),
            Part::Effort => definition_of(storage, repo)?
                .effort
                .map(|f| f.id)
                .ok_or_else(|| missing(repo, "Effort field"))?
                .into(),
            Part::Status | Part::Milestone => None,
        };
        return Ok(Some(Resolved {
            part,
            field_id,
            target: None,
        }));
    };
    let (field_id, target) = match part {
        Part::Status => (
            None,
            status_target(repo, &definition_of(storage, repo)?, name)?,
        ),
        Part::Priority => {
            let (field, target) = option_target(
                repo,
                &definition_of(storage, repo)?.priority,
                "Priority",
                name,
            )?;
            (Some(field), target)
        }
        Part::Effort => {
            let (field, target) =
                option_target(repo, &definition_of(storage, repo)?.effort, "Effort", name)?;
            (Some(field), target)
        }
        Part::Milestone => (None, milestone_target(storage, repo, name)?),
    };
    Ok(Some(Resolved {
        part,
        field_id,
        target: Some(target),
    }))
}

/// Loads the issues an action names with the queue applied, new ones included: a change on an
/// issue created in pard waits for the create and follows its new id.
fn load_issues(
    storage: &Storage,
    issue_ids: Vec<String>,
) -> Result<(Vec<Issue>, ParsedQueue), ActionError> {
    let (new_ids, real_ids): (Vec<String>, Vec<String>) = issue_ids
        .into_iter()
        .partition(|id| id.starts_with(NEW_ISSUE_PREFIX));
    let new_ids: Vec<String> = {
        let mut seen = BTreeSet::new();
        new_ids
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .collect()
    };
    let (mut issues, _) = if real_ids.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        load_shown_issues(storage, real_ids)?
    };
    let parsed = overlay::parse(&write_queue::entries(&storage.state)?);
    if !new_ids.is_empty() {
        let created = overlay::created_issues(&parsed);
        for id in new_ids {
            let mut issue = created
                .iter()
                .find(|issue| issue.node_id == id)
                .cloned()
                .ok_or_else(|| ActionError::UnknownIssue(id.clone()))?;
            let waiting = parsed.iter().any(|(entry, m)| {
                entry.state != write_queue::EntryState::Rejected
                    && matches!(m, Mutation::CreateIssue { issue_id, .. } if *issue_id == id)
            });
            if !waiting {
                return Err(ActionError::NotCreatedYet(id));
            }
            overlay::apply_issues(std::slice::from_mut(&mut issue), &parsed);
            issues.push(issue);
        }
    }
    Ok((issues, parsed))
}

/// Queues one change of planning across one or many issues, all or nothing: when a repository
/// lacks the status, field, option or milestone, nothing is queued and the error names it. An
/// issue that already shows the value queues nothing.
pub(crate) fn propose(
    storage: &Storage,
    issue_ids: Vec<String>,
    change: PlanningChange,
) -> Result<Changed, ActionError> {
    if issue_ids.is_empty() {
        return Ok(Changed::default());
    }
    let (issues, parsed) = load_issues(storage, issue_ids)?;
    let mut writes = Vec::new();
    let mut affected = Vec::new();
    for issue in issues {
        let Some(resolved) = resolve(storage, &issue.repo, &issue.planning, &change)? else {
            continue;
        };
        let base = text_of(resolved.part, &issue.planning);
        let target_name = resolved.target.as_ref().map(|t| t.name.as_str());
        if base.as_deref().map(str::to_lowercase) == target_name.map(str::to_lowercase) {
            continue;
        }
        affected.push(issue.node_id.clone());
        writes.push(Mutation::SetIssuePlanning(Write {
            on_new_issue: issue.node_id.starts_with(NEW_ISSUE_PREFIX),
            issue_id: issue.node_id,
            repo: issue.repo,
            part: resolved.part,
            field_id: resolved.field_id,
            target: resolved.target,
            base,
        }));
    }
    queue_multi_issue_changes(storage, &parsed, affected, writes, Vec::new())
}

/// Closing or reopening as a status write, when the repository's statuses are known and have
/// one for it: Closed lands on the first Completed status, Open on the first Backlog one other
/// than Draft. `None` sends the old close or reopen.
pub(crate) fn state_as_status(
    storage: &Storage,
    issue: &Issue,
    state: IssueState,
) -> Result<Option<Write>, crate::db::DbError> {
    let repo = issue.repo.clone();
    let Some(definition) = storage
        .cache_reader
        .call(move |c| definitions::read_one(c, &repo))?
    else {
        return Ok(None);
    };
    let category = match state {
        IssueState::Closed => StatusCategory::Completed,
        IssueState::Open => StatusCategory::Backlog,
    };
    Ok(definition.first_of(category).map(|status| Write {
        issue_id: issue.node_id.clone(),
        repo: issue.repo.clone(),
        part: Part::Status,
        field_id: None,
        target: Some(Target {
            id: status.id.clone(),
            name: status.name.clone(),
            category: Some(status.category),
            number: None,
        }),
        base: text_of(Part::Status, &issue.planning),
        on_new_issue: false,
    }))
}

/// Resolves what the new-issue form picked against the repository, all or nothing.
pub(crate) fn resolve_picks(
    storage: &Storage,
    repo: &RepoRef,
    planning: &NewIssuePlanning,
    labels: Vec<String>,
) -> Result<NewPicks, ActionError> {
    let mut picks = NewPicks::default();
    if planning != &NewIssuePlanning::default() {
        let definition = definition_of(storage, repo)?;
        if let Some(name) = &planning.status {
            picks.status = Some(status_target(repo, &definition, name)?);
        }
        if let Some(name) = &planning.priority {
            let (field, target) = option_target(repo, &definition.priority, "Priority", name)?;
            picks.priority_field_id = Some(field);
            picks.priority = Some(target);
        }
        if let Some(name) = &planning.effort {
            let (field, target) = option_target(repo, &definition.effort, "Effort", name)?;
            picks.effort_field_id = Some(field);
            picks.effort = Some(target);
        }
        if let Some(title) = &planning.milestone {
            picks.milestone = Some(milestone_target(storage, repo, title)?);
        }
    }
    let wanted: Vec<String> = labels
        .into_iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let (repo_owned, names) = (repo.clone(), wanted.clone());
    picks.labels = storage.cache_reader.call(move |c| {
        names
            .iter()
            .map(|name| {
                Ok(Label {
                    name: name.clone(),
                    color: replica::label_color_of(c, &repo_owned, name)?,
                })
            })
            .collect()
    })?;
    Ok(picks)
}
