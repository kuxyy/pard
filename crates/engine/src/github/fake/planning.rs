//! Native issue planning in the fake GitHub (ADR-0012, api-proof.md › Native issue planning):
//! statuses with categories that open and close the issue, the owner's Priority and Effort
//! fields, milestones, and the definitions query.
//!
//! By default every repository offers GitHub's eight statuses, with the node ids GitHub gave,
//! and no issue fields, like an owner who never turned them on.

use super::{FakeGithub, State, fails_the_whole_query};
use crate::github::{GithubError, IssuePlanningChange, Metered, NewIssuePicks, PlanningOp, Usage};
use crate::model::{IssueState, RemoteIssue, RepoRef};
use crate::planning::{IssueMilestone, IssueStatus, RepoPlanning, StatusCategory, StatusOption};

/// GitHub's eight statuses, in its order, with the ids it answers in every repository.
pub fn default_statuses() -> Vec<StatusOption> {
    let status = |id: &str, name: &str, category| StatusOption {
        id: id.into(),
        name: name.into(),
        category,
    };
    vec![
        status("IS_kgAA", "Draft", StatusCategory::Backlog),
        status("IS_kgAC", "Backlog", StatusCategory::Backlog),
        status("IS_kgAD", "Todo", StatusCategory::Planned),
        status("IS_kgAE", "In progress", StatusCategory::Started),
        status("IS_kgAI", "In review", StatusCategory::Started),
        status("IS_kgAF", "Done", StatusCategory::Completed),
        status("IS_kgAG", "Not planned", StatusCategory::NotPlanned),
        status("IS_kgAH", "Duplicate", StatusCategory::Duplicate),
    ]
}

impl FakeGithub {
    /// What `repo` offers to plan with, as the test says: replaces the default statuses and no
    /// fields.
    pub fn set_repo_planning(&self, planning: RepoPlanning) {
        self.lock()
            .planning_defs
            .insert(planning.repo.clone(), planning);
    }
}

impl FakeGithub {
    /// GitHub stops showing what `repo` offers: its definitions leave the answers.
    pub fn hide_planning(&self, repo: &RepoRef) {
        self.lock().planning_hidden.insert(repo.clone());
    }

    /// Every planning write that went through, oldest first.
    pub fn planning_writes(&self) -> Vec<IssuePlanningChange> {
        self.lock().planning_writes.clone()
    }

    /// How many mutations each `batch_issue_writes` call carried, oldest first.
    pub fn issue_batch_sizes(&self) -> Vec<usize> {
        self.lock().issue_batch_sizes.clone()
    }
}

impl State {
    /// What `repo` offers now.
    pub(super) fn repo_definition(&self, repo: &RepoRef) -> RepoPlanning {
        self.planning_defs
            .get(repo)
            .cloned()
            .unwrap_or_else(|| RepoPlanning {
                repo: repo.clone(),
                statuses: default_statuses(),
                priority: None,
                effort: None,
            })
    }

    /// Gives `issue` the status `status`, and the open or closed state its category means.
    fn set_status(issue: &mut RemoteIssue, status: &StatusOption) {
        issue.planning.status = Some(IssueStatus {
            name: status.name.clone(),
            category: status.category,
        });
        issue.state = if status.category.is_closed() {
            IssueState::Closed
        } else {
            IssueState::Open
        };
    }

    /// `closeIssue` sets Done and `reopenIssue` sets Backlog, as GitHub's answer shows.
    pub(super) fn follow_state(&self, issue: &mut RemoteIssue) {
        let wanted = if issue.state == IssueState::Closed {
            StatusCategory::Completed
        } else {
            StatusCategory::Backlog
        };
        let definition = self.repo_definition(&issue.repo);
        if let Some(status) = definition.first_of(wanted) {
            Self::set_status(issue, status);
        }
    }

    fn set_field(
        definition: &RepoPlanning,
        issue: &mut RemoteIssue,
        field_id: &str,
        option_id: Option<&str>,
    ) -> Result<(), GithubError> {
        let is_priority = definition
            .priority
            .as_ref()
            .is_some_and(|f| f.id == field_id);
        let is_effort = definition.effort.as_ref().is_some_and(|f| f.id == field_id);
        let field = if is_priority {
            &definition.priority
        } else if is_effort {
            &definition.effort
        } else {
            return Err(GithubError::NotFound(format!("issue field {field_id}")));
        };
        let name = match option_id {
            None => None,
            Some(id) => Some(
                field
                    .iter()
                    .flat_map(|f| &f.options)
                    .find(|o| o.id == id)
                    .map(|o| o.name.clone())
                    .ok_or_else(|| GithubError::NotFound(format!("option {id}")))?,
            ),
        };
        if is_priority {
            issue.planning.priority = name;
        } else {
            issue.planning.effort = name;
        }
        Ok(())
    }

    fn milestone_by_id(&self, repo: &RepoRef, id: &str) -> Result<IssueMilestone, GithubError> {
        self.releases
            .get(repo)
            .and_then(|r| r.milestones.values().find(|m| m.node_id == id))
            .map(|m| IssueMilestone {
                number: m.number,
                title: m.title.clone(),
            })
            .ok_or_else(|| GithubError::NotFound(format!("milestone {id}")))
    }

    /// One planning write, as GitHub does it. The issue's `updated_at` moves.
    pub(super) fn apply_planning(
        &mut self,
        change: &IssuePlanningChange,
        now: &str,
    ) -> Result<RemoteIssue, GithubError> {
        let definition = self.repo_definition(&change.repo);
        let milestone = match &change.op {
            PlanningOp::Milestone {
                milestone_id: Some(id),
            } => Some(self.milestone_by_id(&change.repo, id)?),
            _ => None,
        };
        self.project_rev += 1;
        let repo = self
            .repos
            .get_mut(&change.repo)
            .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
        let issue = repo
            .issues
            .values_mut()
            .find(|i| i.node_id == change.issue_id)
            .ok_or_else(|| GithubError::NotFound(change.issue_id.clone()))?;
        match &change.op {
            PlanningOp::Status { status_id } => {
                let status = definition
                    .statuses
                    .iter()
                    .find(|s| &s.id == status_id)
                    .ok_or_else(|| GithubError::NotFound(format!("status {status_id}")))?;
                Self::set_status(issue, status);
            }
            PlanningOp::Field {
                field_id,
                option_id,
            } => Self::set_field(&definition, issue, field_id, option_id.as_deref())?,
            PlanningOp::Milestone { .. } => issue.planning.milestone = milestone,
        }
        issue.updated_at = now.to_string();
        let issue = issue.clone();
        repo.issues_rev += 1;
        self.planning_writes.push(change.clone());
        Ok(issue)
    }

    /// What `createIssue` sets besides the text: the status (Backlog when none), the issue
    /// fields, the milestone and the labels.
    pub(super) fn apply_picks(
        &self,
        issue: &mut RemoteIssue,
        picks: &NewIssuePicks,
    ) -> Result<(), GithubError> {
        let definition = self.repo_definition(&issue.repo);
        let status = match &picks.status_id {
            Some(id) => definition.statuses.iter().find(|s| &s.id == id),
            None => definition.first_of(StatusCategory::Backlog),
        };
        match status {
            Some(status) => Self::set_status(issue, status),
            None if picks.status_id.is_some() => {
                return Err(GithubError::NotFound("status".into()));
            }
            None => {}
        }
        for choice in &picks.fields {
            Self::set_field(
                &definition,
                issue,
                &choice.field_id,
                Some(&choice.option_id),
            )?;
        }
        if let Some(id) = &picks.milestone_id {
            issue.planning.milestone = Some(self.milestone_by_id(&issue.repo, id)?);
        }
        issue.labels = self.resolve_labels(&issue.repo, &picks.labels)?;
        Ok(())
    }
}

impl FakeGithub {
    pub(super) fn do_set_issue_planning(
        &self,
        change: &IssuePlanningChange,
    ) -> Result<Metered<RemoteIssue>, GithubError> {
        let mut state = self.lock();
        let now = state.begin_write("set_issue_planning")?;
        let issue = state.apply_planning(change, &now)?;
        state.answer(issue)
    }

    pub(super) fn do_list_planning(
        &self,
        repos: &[RepoRef],
    ) -> Result<Metered<Vec<RepoPlanning>>, GithubError> {
        const NAME: &str = "list_planning";
        if repos.is_empty() {
            return Ok(Metered {
                value: Vec::new(),
                usage: Usage::NONE,
            });
        }
        let state = self.lock();
        if let Some(error) = repos
            .iter()
            .filter_map(|r| state.failing.get(r))
            .find(|e| fails_the_whole_query(e))
            .cloned()
        {
            drop(state);
            self.charge(NAME, Usage::NONE);
            return Err(error);
        }
        let value = repos
            .iter()
            .filter(|r| {
                state.repos.contains_key(*r)
                    && !state.failing.contains_key(*r)
                    && !state.planning_hidden.contains(*r)
            })
            .map(|r| state.repo_definition(r))
            .collect();
        drop(state);
        let usage = Usage::graphql(1);
        self.charge(NAME, usage);
        Ok(Metered { value, usage })
    }
}
