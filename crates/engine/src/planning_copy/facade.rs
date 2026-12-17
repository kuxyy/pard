//! The engine's three calls for the planning copy (ADR-0012): which Projects can be copied from,
//! what a copy would do, and the copy itself.
//!
//! A read of a Project is kept in memory only, for that Project: asking again with other choices
//! costs nothing, and the copy plans over the same read. Nothing of it reaches `cache.db` or
//! `state.db`; the writes go through the issue planning queue (`send::planning`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::plan::{Choices, Plan, plan};
use crate::db::DbError;
use crate::github::{
    CopyAnswer, CopyHead, CopyItem, CopyQuery, CopyableProjects, GithubError, Usage,
};
use crate::planning::PlanningChange;
use crate::replica::Changed;
use crate::send::{self, ActionError};
use crate::{Engine, Entity};

/// One Project as it was read: its fields and every item.
pub(crate) struct ProjectRead {
    head: CopyHead,
    items: Vec<CopyItem>,
}

/// The reads kept in memory, by Project id.
#[derive(Default)]
pub(crate) struct CopyReads(Mutex<HashMap<String, Arc<ProjectRead>>>);

impl CopyReads {
    fn get(&self, project_id: &str) -> Option<Arc<ProjectRead>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(project_id)
            .cloned()
    }

    fn keep(&self, project_id: &str, read: Arc<ProjectRead>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(project_id.to_string(), read);
    }
}

/// Why a planning copy call did not go through.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// The token lacks `project` and `read:project`: ask the user to allow pard to read their
    /// Projects.
    #[error("pard needs permission to read your GitHub Projects")]
    NeedsPermission,
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Queue(#[from] ActionError),
}

impl CopyError {
    /// A stable name for the reason, for the UI to branch on.
    pub fn code(&self) -> &'static str {
        match self {
            CopyError::NeedsPermission => "needs-permission",
            CopyError::Github(GithubError::RateLimited { .. }) => "rate-limited",
            CopyError::Github(_) => "github",
            CopyError::Db(_) => "storage",
            CopyError::Queue(_) => "queue",
        }
    }
}

/// What a copy queued.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyOutcome {
    /// How many issues the copy changes.
    pub issues_changed: usize,
    /// What the queued writes changed, for the app to tell the UI.
    pub changed: Changed,
}

impl Engine {
    /// The GitHub Projects the account can read, closed ones left out, or that the token needs
    /// permission first. Asked of GitHub each time; the spend counts against the Budget.
    pub async fn copyable_projects(&self) -> Result<CopyableProjects, GithubError> {
        let found = self.github.list_copyable_projects().await;
        let spent = match &found {
            Ok(found) => found.usage,
            Err(_) => Usage::NONE,
        };
        self.record_spend(spent).await;
        Ok(match found?.value {
            CopyableProjects::Found(mut projects) => {
                projects.retain(|p| !p.closed);
                CopyableProjects::Found(projects)
            }
            CopyableProjects::NeedsPermission => CopyableProjects::NeedsPermission,
        })
    }

    /// What copying `project_id` would do with these `choices`. Reads every item live, page by
    /// page, and keeps the read in memory; with `refresh` it reads again even if it has one.
    /// Nothing is written.
    pub async fn preview_planning_copy(
        &self,
        project_id: &str,
        choices: &Choices,
        refresh: bool,
    ) -> Result<Plan, CopyError> {
        let read = self.project_read(project_id, refresh).await?;
        self.plan_over(&read, choices)
    }

    /// Copies the Project's planning onto the issues, by the plan these `choices` make over the
    /// read already kept (a new one when there is none), against the issues as they show now.
    /// The changes are queued like every planning write: they show at once, go in batches of
    /// 20, survive a restart and follow the Budget. Running it twice changes nothing the
    /// second time.
    pub async fn copy_planning(
        &self,
        project_id: &str,
        choices: &Choices,
    ) -> Result<CopyOutcome, CopyError> {
        let read = self.project_read(project_id, false).await?;
        let plan = self.plan_over(&read, choices)?;
        // One action per distinct change, over all the issues that get it.
        let mut groups: Vec<(PlanningChange, Vec<String>)> = Vec::new();
        for issue in &plan.changes {
            for change in &issue.changes {
                match groups.iter_mut().find(|(c, _)| c == change) {
                    Some((_, ids)) => ids.push(issue.issue_id.clone()),
                    None => groups.push((change.clone(), vec![issue.issue_id.clone()])),
                }
            }
        }
        let mut changed = Changed::default();
        for (change, ids) in groups {
            changed.extend(send::planning::propose(&self.storage, ids, change)?);
        }
        changed.dedup();
        Ok(CopyOutcome {
            issues_changed: changed.issues.len(),
            changed,
        })
    }

    /// The Project as read, from memory or from GitHub. A read that fails keeps nothing.
    async fn project_read(
        &self,
        project_id: &str,
        refresh: bool,
    ) -> Result<Arc<ProjectRead>, CopyError> {
        if !refresh && let Some(read) = self.copy_reads.get(project_id) {
            return Ok(read);
        }
        let mut head = None;
        let mut items = Vec::new();
        let mut after = None;
        let mut spent = Usage::NONE;
        let outcome = loop {
            let page = self
                .github
                .read_project_for_copy(CopyQuery {
                    project_id: project_id.to_string(),
                    after: after.take(),
                })
                .await;
            match page {
                Err(error) => break Err(CopyError::Github(error)),
                Ok(answered) => {
                    spent = spent.plus(answered.usage);
                    match answered.value {
                        CopyAnswer::NeedsPermission => break Err(CopyError::NeedsPermission),
                        CopyAnswer::Page(page) => {
                            head = head.or(page.head);
                            items.extend(page.items);
                            after = page.end_cursor;
                            if after.is_none() {
                                break Ok(());
                            }
                        }
                    }
                }
            }
        };
        self.record_spend(spent).await;
        outcome?;
        let read = Arc::new(ProjectRead {
            head: head.unwrap_or_else(|| CopyHead {
                id: project_id.to_string(),
                title: String::new(),
                fields: Vec::new(),
            }),
            items,
        });
        self.copy_reads.keep(project_id, read.clone());
        Ok(read)
    }

    /// The plan for a read against what the cache holds now, the queue applied.
    fn plan_over(&self, read: &ProjectRead, choices: &Choices) -> Result<Plan, CopyError> {
        let chosen = self.sources()?.repos;
        let issues = self.read(None, Some(Entity::Issues))?.issues;
        let definitions = self.read(None, Some(Entity::Planning))?.planning;
        let milestones = self.read(None, Some(Entity::Milestones))?.milestones;
        Ok(plan(
            &read.head,
            &read.items,
            &issues,
            &definitions,
            &milestones,
            &chosen,
            choices,
        ))
    }

    async fn record_spend(&self, spent: Usage) {
        if spent != Usage::NONE {
            self.scheduler
                .lock()
                .await
                .record(&self.storage.cache, spent);
        }
    }
}
